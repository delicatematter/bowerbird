import { useEffect, useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, Poster, toOperationError, useChoices, useLoad } from "../common";
import { Link, navigate } from "../router";
import { ScopePicker, ScopePreview, inScope, type Episode } from "../scope";
import type {
  Kind,
  Scope,
  TitleLookupOutput,
  TitleMetadata,
  TitleSearchOutput,
  Want,
} from "../types";
import { KIND_LABEL, isShow, profileWords } from "../words";

const KINDS: Kind[] = ["film", "series", "daily_show", "anime"];

/** What will be wanted: a search result, or a name typed by hand that stays pending until matched. */
type Pick = { kind: Kind; name: string; year?: number; tmdb_id?: number; poster?: string | null };

export function AddWant() {
  const [kind, setKind] = useState<Kind>("film");
  const [name, setName] = useState("");
  const [year, setYear] = useState("");
  const [results, setResults] = useState<TitleMetadata[]>();
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<OperationError>();
  const [pick, setPick] = useState<Pick>();

  const typedYear = /^\d{4}$/.test(year.trim()) ? Number(year.trim()) : undefined;

  const search = (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim()) return;
    setSearching(true);
    setSearchError(undefined);
    setResults(undefined);
    setPick(undefined);
    call<TitleSearchOutput>("title_search", { kind, name: name.trim(), year: typedYear })
      .then((found) => setResults(found.titles))
      .catch((e: unknown) => setSearchError(toOperationError(e)))
      .finally(() => setSearching(false));
  };

  return (
    <section>
      <div className="page-head">
        <h1>Add a Want</h1>
      </div>
      <form className="toolbar" onSubmit={search}>
        <div className="segmented" role="group" aria-label="Kind">
          {KINDS.map((k) => (
            <button key={k} type="button" className={kind === k ? "on" : undefined} onClick={() => setKind(k)}>
              {KIND_LABEL[k]}
            </button>
          ))}
        </div>
        <input
          type="search"
          placeholder={`${KIND_LABEL[kind]} name`}
          value={name}
          onChange={(event) => setName(event.target.value)}
          autoFocus
        />
        <input
          className="year"
          inputMode="numeric"
          placeholder="Year"
          value={year}
          onChange={(event) => setYear(event.target.value)}
        />
        <button type="submit" className="primary" disabled={!name.trim() || searching}>
          Search
        </button>
      </form>

      {searching && <Loading />}
      {searchError && (
        <>
          <ErrorBox error={searchError} />
          <div className="panel">
            <p>
              You can still add it by name: it waits as <b>not matched yet</b> until the metadata source can find it.
            </p>
            <button
              type="button"
              onClick={() => setPick({ kind, name: name.trim(), year: typedYear })}
              disabled={!name.trim()}
            >
              Add “{name.trim()}”{typedYear ? ` (${typedYear})` : ""} as a {KIND_LABEL[kind].toLowerCase()}
            </button>
          </div>
        </>
      )}
      {results && results.length === 0 && (
        <p className="muted">Nothing found. Try another spelling, or leave the year out.</p>
      )}
      {results && results.length > 0 && !pick && (
        <ul className="results">
          {results.map((found) => (
            <li key={found.ids.tmdb_id ?? found.name}>
              <button
                type="button"
                className="result"
                onClick={() =>
                  setPick({
                    kind: found.kind,
                    name: found.name,
                    year: found.year ?? undefined,
                    tmdb_id: found.ids.tmdb_id ?? undefined,
                    poster: found.poster,
                  })
                }
              >
                <Poster name={found.name} url={found.poster} small />
                <span>
                  <span className="card-name">{found.name}</span>
                  <span className="card-meta"> {found.year ?? "Year unknown"}</span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {pick && <WantForm key={`${pick.kind}:${pick.tmdb_id ?? pick.name}`} pick={pick} onBack={() => setPick(undefined)} />}
    </section>
  );
}

function WantForm({ pick, onBack }: { pick: Pick; onBack: () => void }) {
  const show = isShow(pick.kind);
  const choices = useChoices();
  const lookup = useLoad<Episode[]>(async () => {
    if (!show || pick.tmdb_id == null) return [];
    const found = await call<TitleLookupOutput>("title_lookup", { kind: pick.kind, tmdb_id: pick.tmdb_id });
    return found.title.parts.flatMap((part) =>
      part.season != null && part.number != null ? [{ season: part.season, number: part.number, name: part.name }] : [],
    );
  }, [pick.kind, pick.tmdb_id]);

  const [profile, setProfile] = useState<string>();
  const [library, setLibrary] = useState<string>();
  const [scope, setScope] = useState<Scope>({ selection: "all", future: true });
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<OperationError>();
  const [unmatched, setUnmatched] = useState<{ want: Want; error: OperationError }>();

  // `want_add` refuses a Library that does not hold the Kind.
  const libraries =
    choices.status === "ready"
      ? choices.value.libraries.filter((l) => !l.kinds || l.kinds.includes(pick.kind))
      : [];

  // Pick the first of each once they load, so a person with one Library never has to.
  useEffect(() => {
    if (choices.status !== "ready") return;
    const { profiles } = choices.value;
    setProfile((current) => current ?? profiles.find((p) => p.id === "1080p")?.id ?? profiles[0]?.id);
    setLibrary((current) => current ?? libraries[0]?.id);
  }, [choices.status]);

  const episodes = lookup.status === "ready" ? lookup.value : [];
  const wanted = episodes.filter((episode) => inScope(scope, episode)).length;

  const save = async () => {
    if (!profile || !library) return;
    setSaving(true);
    setError(undefined);
    try {
      const added = await call<Want>("want_add", {
        kind: pick.kind,
        name: pick.name,
        year: pick.year,
        ids: pick.tmdb_id != null ? { tmdb_id: pick.tmdb_id } : {},
        scope: show ? scope : undefined,
        profile_id: profile,
        library_id: library,
      });
      if (pick.tmdb_id != null) {
        // Matching now fills in the episodes. The Want is saved either way: a failure is a notice.
        const failed = await call("want_match", { want_id: added.id, tmdb_id: pick.tmdb_id }).then(
          () => undefined,
          toOperationError,
        );
        if (failed) {
          setUnmatched({ want: added, error: failed });
          return;
        }
      }
      navigate(`/titles/${added.title.id}`);
    } catch (e) {
      setError(toOperationError(e));
      setSaving(false);
    }
  };

  if (unmatched) {
    return (
      <div className="panel want-form">
        <p className="notice">
          Added {pick.name}, but matching it to the metadata source failed: {unmatched.error.message}. It waits as{" "}
          <b>not matched yet</b>, and Bowerbird tries again on its own.
        </p>
        <div className="actions">
          <Link to={`/titles/${unmatched.want.title.id}`}>Open {pick.name}</Link>
        </div>
      </div>
    );
  }

  return (
    <div className="panel want-form">
      <div className="want-form-head">
        <Poster name={pick.name} url={pick.poster} small />
        <div className="want-form-title">
          <h2>
            {pick.name} {pick.year != null && <span className="muted">({pick.year})</span>}
          </h2>
          <p className="muted">
            {KIND_LABEL[pick.kind]}
            {pick.tmdb_id == null && " · not matched yet"}
          </p>
        </div>
        <button type="button" className="link" onClick={onBack}>
          Pick another
        </button>
      </div>

      {choices.status === "loading" && <Loading />}
      {choices.status === "failed" && <ErrorBox error={choices.error} />}
      {choices.status === "ready" && (
        <>
          <h3>Quality</h3>
          <div className="choices" role="radiogroup" aria-label="Profile">
            {choices.value.profiles.map((p) => (
              <label key={p.id} className={p.id === profile ? "choice on" : "choice"}>
                <input type="radio" name="profile" checked={p.id === profile} onChange={() => setProfile(p.id)} />
                <span className="choice-name">
                  {p.id}
                  {p.origin === "config" && <span className="muted"> · yours</span>}
                </span>
                <span className="choice-words">{profileWords(p)}</span>
              </label>
            ))}
          </div>

          <h3>Library</h3>
          {libraries.length === 0 ? (
            <ErrorBox
              error={{
                kind: "invalid_input",
                message: `No Library takes this kind (${KIND_LABEL[pick.kind]}).`,
                hint: "Add one in config/libraries/, or add this kind to the kinds of one there.",
              }}
            />
          ) : (
            <select value={library} onChange={(event) => setLibrary(event.target.value)}>
              {libraries.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.path ? `${item.id} · ${item.path}` : item.id}
                </option>
              ))}
            </select>
          )}

          {show && (
            <>
              <h3>Episodes</h3>
              {lookup.status === "loading" && <Loading />}
              {lookup.status === "failed" && <ErrorBox error={lookup.error} />}
              {lookup.status === "ready" && (
                <>
                  <ScopePicker episodes={episodes} scope={scope} onChange={setScope} />
                  {episodes.length > 0 && <ScopePreview wanted={wanted} skipped={episodes.length - wanted} />}
                </>
              )}
            </>
          )}

          {error && <ErrorBox error={error} />}
          <div className="actions">
            <button type="button" className="primary" onClick={save} disabled={saving || !profile || !library}>
              {saving ? "Adding…" : show ? "Want this show" : "Want this film"}
            </button>
          </div>
        </>
      )}
    </div>
  );
}
